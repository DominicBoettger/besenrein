import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { access, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

const [modules, assets, bins] = process.argv
  .slice(2)
  .map((path) => resolve(path));
assert.ok(
  modules && assets && bins,
  "Pass the npm prefix, UI build, and Rust binary directories",
);
await Promise.all(
  [
    join(assets, "index.html"),
    ...["besenrein-service", "besenrein-sim"].map((n) => join(bins, n)),
  ].map((p) => access(p)),
);
const require = createRequire(join(modules, "package.json"));
process.env.AWS_LAMBDA_JS_RUNTIME = "nodejs22.x"; // Load the bundled Linux NSS libraries.
process.env.FONTCONFIG_PATH ??= "/etc/fonts";
const { default: chromium } = await import(
  pathToFileURL(require.resolve("@sparticuz/chromium"))
);
const { chromium: playwright } = require("playwright-core");
const browser = await playwright.launch({
  executablePath: await chromium.executablePath(),
  args: ["--disable-gpu", "--disable-dev-shm-usage"],
});
const host = "127.0.0.1";
const root = await mkdtemp(join(tmpdir(), "j15-ui-"));
const sockets = [];
const children = [];
try {
  for (let i = 0; i < 4; i++) {
    const socket = createServer((connection) => connection.destroy());
    socket.listen(0, host);
    await once(socket, "listening");
    sockets.push(socket);
  }
  const [httpPort, mqttPort, tlsPort, brokerPort] = sockets.map(
    (s) => s.address().port,
  );
  const origin = "http://" + host + ":" + httpPort;
  await mkdir(join(root, "userdata", "ai_models"), { recursive: true });
  await writeFile(
    join(root, "userdata", "ai_models", "cod-detect-large.bin"),
    "",
  );
  await mkdir(join(root, "bin"));
  await writeFile(
    join(root, "bin", "iw"),
    "#!/bin/sh\nprintf 'Connected to 02:00:00:00:00:01 (on wlan0)\\nSSID: Test\\n'\n",
    { mode: 0o700 },
  );
  await writeFile(
    join(root, "bin", "ip"),
    "#!/bin/sh\necho '2: wlan0 inet 192.0.2.1/24 scope global wlan0'\n",
    { mode: 0o700 },
  );
  const env = {
    ...process.env,
    J15_ROOT: root,
    J15_HEALTH_FILE: join(root, "health.json"),
    J15_UI_DIR: assets,
    VALETUDO_CONFIG_PATH: join(root, "config.json"),
    J15_HTTP_BIND: host + ":" + httpPort,
    MIDEA_DEMO: "1",
    MIDEA_EMBEDDED_ROOT: root,
    MIDEA_TLS_DIR: join(root, "tls"),
    MIDEA_MQTT_BIND: host + ":" + mqttPort,
    MIDEA_HTTPS_BIND: host + ":" + tlsPort,
    MQTT_TEST_HOST: host,
    MQTT_TEST_PORT: String(brokerPort),
  };
  await Promise.all(
    sockets
      .slice(0, 3)
      .map((socket) => new Promise((done) => socket.close(done))),
  );
  for (const name of ["besenrein-service", "besenrein-sim"]) {
    children.push(
      spawn(
        join(bins, name),
        name === "besenrein-sim" ? ["fixtures/scenarios/driving.json"] : [],
        { env, stdio: ["ignore", "ignore", "inherit"] },
      ),
    );
  }
  const deadline = Date.now() + 15000;
  while (true) {
    assert.ok(
      children.every((c) => c.exitCode === null),
      "Test service or simulator exited",
    );
    try {
      const map = await (
        await fetch(origin + "/api/v2/robot/state/map")
      ).json();
      if (map.layers?.some((layer) => layer.type === "segment")) break;
    } catch {
      /* The HTTP server and firmware start asynchronously. */
    }
    assert.ok(Date.now() < deadline, "Simulator map did not arrive");
    await delay(100);
  }
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
  });
  const failures = [];
  page.on("pageerror", (error) => failures.push(String(error)));
  page.on("response", (r) => {
    if (r.status() >= 400) failures.push(r.status() + " " + r.url());
  });
  await page.route("**/*", (route) =>
    new URL(route.request().url()).origin === origin
      ? route.continue()
      : route.abort(),
  );
  await page.goto(origin, { waitUntil: "domcontentloaded" });
  const map = page.locator("canvas");
  await map.waitFor();
  await page.waitForFunction(() => {
    const c = document.querySelector("canvas");
    if (!c) return false;
    const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    return d.some((v, i) => i % 4 === 3 && v > 0);
  });
  async function captureFrame() {
    return page.evaluate(async () => {
      const data = await (await fetch("/api/v2/robot/state/map")).json();
      const robot = data.entities.find((e) => e.type === "robot_position"),
        path = data.entities.find((e) => e.type === "path");
      return {
        robot: JSON.stringify(robot?.points),
        points: path?.points?.length || 0,
        image: document.querySelector("canvas").toDataURL(),
      };
    });
  }
  const initial = await captureFrame();
  const movedBy = Date.now() + 12000;
  while (true) {
    const frame = await captureFrame();
    if (
      frame.robot !== initial.robot &&
      frame.points > initial.points &&
      frame.image !== initial.image
    )
      break;
    assert.ok(
      Date.now() < movedBy,
      "Growing robot path did not reach the canvas",
    );
    await delay(150);
  }
  await page.getByRole("button", { name: "Karte", exact: true }).click();
  await page.getByRole("button", { name: "Sperrbereiche" }).click();
  await page.getByRole("button", { name: "Hinzufügen", exact: true }).waitFor();
  const area = await map.boundingBox();
  await page.mouse.move(area.x + area.width * 0.4, area.y + area.height * 0.3);
  await page.mouse.down();
  await page.mouse.move(
    area.x + area.width * 0.46,
    area.y + area.height * 0.42,
    { steps: 4 },
  );
  await page.mouse.up();
  const restrictionCmd = page.waitForResponse(
    (r) =>
      r.request().method() === "PUT" &&
      r.url().endsWith("/CombinedVirtualRestrictionsCapability"),
  );
  await page.getByRole("button", { name: "Speichern", exact: true }).click();
  const restrictionReply = await restrictionCmd;
  assert.equal(restrictionReply.status(), 200);
  const drawn = restrictionReply.request().postDataJSON();
  assert.equal(drawn.virtualWalls.length, 0);
  assert.equal(drawn.restrictedZones.length, 1);
  assert.equal(drawn.restrictedZones[0].type, "regular");
  const { pA, pC } = drawn.restrictedZones[0].points;
  assert.ok(pA.x < pC.x && pA.y < pC.y);
  assert.ok([pA.x, pA.y, pC.x, pC.y].every((v) => v % 5 === 0));
  await page
    .getByRole("heading", { name: "Karte", exact: true })
    .first()
    .waitFor();
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("button", { name: "Pause", exact: true }).click();
  await page.getByText("Pausiert", { exact: true }).first().waitFor();
  await page.getByRole("button", { name: "Fortsetzen", exact: true }).click();
  await page.getByRole("button", { name: "Pause", exact: true }).waitFor();
  await page.getByRole("button", { name: "Räume wählen" }).click();
  await page.getByRole("checkbox").first().check();
  await page.getByRole("button", { name: "Als Favorit speichern" }).click();
  await page.getByLabel("Name", { exact: true }).fill("Browser");
  await page.getByRole("button", { name: "Speichern", exact: true }).click();
  await page.getByRole("heading", { name: "Browser" }).waitFor();
  const fav = await (await fetch(origin + "/api/v2/favorites")).json();
  assert.ok(
    fav.some((f) => f.name === "Browser" && f.haButton && f.kind === "rooms"),
  );
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("button", { name: "Zonen", exact: true }).click();
  await page.getByRole("button", { name: /Hinzufügen/ }).click();
  assert.equal(await page.getByRole("spinbutton").count(), 5);
  page.on("dialog", (dialog) => dialog.accept());
  const zoneCmd = page.waitForResponse(
    (r) =>
      r.request().method() === "PUT" &&
      r.url().endsWith("/ZoneCleaningCapability"),
  );
  await page.getByRole("button", { name: "Starten", exact: true }).click();
  const options = page.getByRole("dialog");
  assert.equal(await options.getByLabel("Gültigkeit").inputValue(), "once");
  await options.getByLabel("Saugkraft").selectOption("low");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Reinigung starten" })
    .click();
  assert.equal((await zoneCmd).status(), 200);
  async function stop() {
    const res = await fetch(
      origin + "/api/v2/robot/capabilities/BasicControlCapability",
      {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ action: "stop" }),
      },
    );
    assert.ok(res.ok);
    await page.waitForFunction(
      async () => {
        const attrs = await (
          await fetch("/api/v2/robot/state/attributes")
        ).json();
        return attrs.some(
          (a) =>
            a.__class === "StatusStateAttribute" &&
            ["idle", "docked"].includes(a.value),
        );
      },
      null,
      { timeout: 10000 },
    );
  }
  await page
    .getByRole("button", { name: "Reinigung beenden", exact: true })
    .click();
  await page.getByRole("button", { name: "Zur Basis", exact: true }).waitFor();
  await page.getByRole("button", { name: "Neu starten", exact: true }).click();
  const whole = page.getByRole("dialog");
  await whole.getByRole("heading", { name: "Startoptionen" }).waitFor();
  assert.equal(
    await whole.getByLabel("Saugkraft").inputValue(),
    "high",
    "temporary fan restored on stop",
  );
  await whole.getByRole("button", { name: "Abbrechen", exact: true }).click();
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("button", { name: "Räume wählen" }).click();
  const roomCmd = page.waitForResponse(
    (r) =>
      r.request().method() === "PUT" &&
      r.url().endsWith("/MapSegmentationCapability"),
  );
  await page.getByRole("button", { name: "Starten", exact: true }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Reinigung starten" })
    .click();
  assert.equal((await roomCmd).status(), 200);
  await stop();
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("button", { name: "Alle ansehen" }).click();
  const favCmd = page.waitForResponse(
    (r) => r.request().method() === "POST" && r.url().endsWith("/start"),
  );
  await page.getByRole("button", { name: "Jetzt starten" }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Reinigung starten" })
    .click();
  assert.equal((await favCmd).status(), 200);
  await page
    .getByRole("button", { name: "Einstellungen", exact: true })
    .click();
  await page.getByRole("button", { name: "Allgemein", exact: true }).click();
  const lock = page.getByRole("switch", {
    name: "Kindersicherung",
    exact: true,
  });
  const prior = await (
    await fetch(origin + "/api/v2/robot/capabilities/KeyLockCapability")
  ).json();
  const waitChange = () =>
    page.waitForResponse(
      (r) =>
        r.request().method() === "PUT" &&
        r.url().endsWith("/KeyLockCapability"),
    );
  for (const expected of [!prior.enabled, prior.enabled]) {
    const ack = waitChange();
    await lock.click();
    assert.ok((await ack).ok());
    await page.waitForFunction(
      ([name, value]) =>
        document
          .querySelector('button[aria-label="' + name + '"][role=switch]')
          ?.getAttribute("aria-checked") === value,
      ["Kindersicherung", String(expected)],
    );
    if (expected) {
      const overview = await browser.newPage();
      try {
        await overview.goto(origin, { waitUntil: "domcontentloaded" });
        await overview
          .getByRole("switch", { name: "Kindersicherung", checked: true })
          .waitFor();
        await overview.route("**/CurrentStatisticsCapability", (route) =>
          route.abort(),
        );
        await overview.route("**/KeyLockCapability", (route) => route.abort(), {
          times: 1,
        });
        await overview.reload({ waitUntil: "domcontentloaded" });
        await overview
          .getByText("Zustand unbekannt · neuer Versuch läuft")
          .waitFor();
        await overview
          .getByRole("switch", { name: "Kindersicherung", checked: true })
          .waitFor({
            timeout: 5000,
          });
      } finally {
        await overview.close();
      }
    }
  }
  await page.getByRole("button", { name: "Zurück", exact: true }).click();
  const customName = "Demo A";
  await page.getByLabel("Anzeigename des Roboters").fill(customName);
  const savedName = page.waitForResponse(
    (r) =>
      r.request().method() === "PUT" &&
      r.url().endsWith("/config/customizations"),
  );
  await page.getByRole("button", { name: "Speichern", exact: true }).click();
  assert.ok((await savedName).ok());
  await page.reload();
  await page.getByRole("heading", { name: customName, exact: true }).waitFor();
  await page
    .getByRole("button", { name: "Einstellungen", exact: true })
    .click();
  await page.getByLabel("Sprache").selectOption("en");
  await page.getByLabel("Language").waitFor();
  for (const size of [
    { width: 390, height: 844 },
    { width: 820, height: 1180 },
  ]) {
    await page.setViewportSize(size);
    await page.route("**/__test_axe.js", (route) =>
      route.fulfill({
        path: require.resolve("axe-core/axe.min.js"),
        contentType: "application/javascript",
      }),
    );
    await page.addScriptTag({ url: origin + "/__test_axe.js" });
    const violations = await page.evaluate(async () =>
      (
        await axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21aa"] })
      ).violations.map((v) => v.id),
    );
    assert.deepEqual(violations, [], "Accessibility at " + size.width);
  }
  await page.close();
  // Distinguish a silent firmware link from an unreachable web service.
  const faultPage = await browser.newPage();
  await faultPage.goto(origin, { waitUntil: "domcontentloaded" });
  await faultPage.getByText("verbunden", { exact: true }).waitFor();
  const stopped = once(children[1], "exit");
  children[1].kill();
  await stopped;
  await faultPage
    .getByRole("status")
    .filter({ hasText: "Roboter antwortet nicht" })
    .waitFor({ timeout: 15000 });
  children.push(
    spawn(
      join(bins, "besenrein-sim"),
      ["fixtures/scenarios/station-error.json"],
      {
        env,
        stdio: ["ignore", "ignore", "inherit"],
      },
    ),
  );
  await faultPage
    .getByRole("alert")
    .filter({ hasText: "Frischwassertank leer" })
    .waitFor({ timeout: 30000 });
  await faultPage
    .getByRole("alert")
    .filter({ hasText: "Frischwassertank leer" })
    .waitFor({ state: "hidden", timeout: 20000 });
  await faultPage.close();
  // C8 records two empty REST reads at the dock. Response codes were not captured.
  // Use two successful empty responses to exercise the client's body handling.
  const transient = await browser.newPage();
  let emptyReads = 0;
  await transient.route("**/api/v2/robot/state", async (route) => {
    if (emptyReads < 2) {
      emptyReads++;
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        body: "",
      });
    } else await route.continue();
  });
  await transient.route("**/api/v2/robot/state/sse", (route) => route.abort());
  await transient.goto(origin, { waitUntil: "domcontentloaded" });
  await transient
    .getByRole("status")
    .filter({ hasText: "Roboter antwortet nicht" })
    .waitFor();
  await transient.getByRole("button", { name: "Erneut verbinden" }).click();
  await transient.unroute("**/api/v2/robot/state/sse");
  await transient.waitForFunction(() =>
    document
      .querySelector("canvas")
      ?.getAttribute("aria-description")
      ?.includes("cm"),
  );
  assert.equal(emptyReads, 2);
  await transient.close();
  const stale = await browser.newPage();
  await stale.route("**/api/v2/robot/state", (route) =>
    route.fulfill({ status: 503, body: "Firmware unavailable" }),
  );
  await stale.route("**/api/v2/robot/state/sse", (route) => route.abort());
  await stale.goto(origin, { waitUntil: "domcontentloaded" });
  await stale
    .getByRole("status")
    .filter({ hasText: "Roboter antwortet nicht" })
    .waitFor();
  assert.ok(
    await stale
      .getByRole("button", { name: "Pause", exact: true })
      .isDisabled(),
  );
  await stale.close();
  const offline = await browser.newPage();
  await offline.route("**/api/v2/robot/state**", (route) => route.abort());
  await offline.goto(origin, { waitUntil: "domcontentloaded" });
  await offline
    .getByRole("status")
    .filter({ hasText: "Webdienst nicht erreichbar" })
    .waitFor();
  await offline.close();
  const measurements = [];
  for (let i = 0; i < 5; i++) {
    const tablet = await browser.newPage({
      viewport: { width: 820, height: 1180 },
    });
    const cdp = await tablet.context().newCDPSession(tablet);
    await cdp.send("Network.enable");
    await cdp.send("Network.emulateNetworkConditions", {
      offline: false,
      latency: 40,
      downloadThroughput: 1250000,
      uploadThroughput: 1250000,
    });
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });
    const start = performance.now();
    await tablet.goto(origin, { waitUntil: "domcontentloaded" });
    await tablet.waitForFunction(() => {
      const c = document.querySelector("canvas");
      return (
        c &&
        c
          .getContext("2d")
          .getImageData(0, 0, c.width, c.height)
          .data.some((v, i) => i % 4 === 3 && v > 0)
      );
    });
    await tablet.getByRole("button", { name: "2,5D", exact: true }).click();
    await tablet.getByRole("button", { name: "2D", exact: true }).waitFor();
    measurements.push(Math.round(performance.now() - start));
    await tablet.close();
  }
  const median = [...measurements].sort((a, b) => a - b)[2];
  console.log(JSON.stringify({ coldStartMilliseconds: measurements, median }));
  assert.ok(median <= 2500, "Tablet interactive budget exceeded");
  assert.deepEqual(failures, []);
  console.log(
    JSON.stringify({
      browser: browser.version(),
      realFlows: [
        "pause",
        "resume",
        "room-favorite",
        "temporary-settings-and-stop",
        "whole-home-start-options",
        "zone-editor",
        "language",
      ],
      accessibility: "mobile and tablet",
    }),
  );
} finally {
  await browser.close();
  for (const proc of children.reverse()) {
    if (proc.exitCode === null && proc.signalCode === null) {
      const ended = once(proc, "exit");
      proc.kill();
      await ended;
    }
  }
  for (const socket of sockets)
    if (socket.listening) await new Promise((done) => socket.close(done));
  await rm(root, { recursive: true, force: true });
}
