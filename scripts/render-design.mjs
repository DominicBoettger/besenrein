// Regenerate the independent design references from local HTML and synthetic map geometry.
import { readFile, readdir, mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import { resolve, join } from "node:path";
import { pathToFileURL } from "node:url";
const require = createRequire(resolve("ui/package.json"));
process.env.AWS_LAMBDA_JS_RUNTIME = "nodejs22.x";
process.env.TMPDIR = resolve(
  process.env.CARGO_TARGET_DIR || "target",
  "visual-chromium-143",
);
await mkdir(process.env.TMPDIR, { recursive: true });
process.env.FONTCONFIG_PATH ??= "/etc/fonts";
const { default: chromium } = await import(
  pathToFileURL(require.resolve("@sparticuz/chromium"))
);
const browser = await require("playwright-core").chromium.launch({
  executablePath: await chromium.executablePath(),
  args: ["--disable-gpu", "--disable-dev-shm-usage"],
});
const dir = "design/artifact";
const boards = JSON.parse(await readFile(join(dir, "canvas.json"))).boards;
const names = [
  "Main",
  "StateIdle",
  "StateError",
  "StateOffline",
  "Map",
  "MapSelect",
  "Schedule",
  "Settings",
  "SetClean",
  "SetSense",
  "SetGeneral",
  "SetStation",
  "Picker",
  "Confirm",
  "Desktop",
  "Desktop",
  "MapScene",
  "MapFlat",
  "Tokens",
  "Catalog",
  "ZoneDraw",
  "Favorites",
  "FavoriteSave",
];
const files = (await readdir("design/screens"))
  .filter((f) => f.endsWith(".png"))
  .sort();
const resources = {};
for (const name of new Set(names))
  resources[name] = await readFile(join(dir, name + ".dc.html"), "utf8");
const styles = [];
for (const [pkg, family] of [
  ["inter", "Inter"],
  ["space-grotesk", "Space Grotesk"],
]) {
  const bytes = await readFile(
    resolve(
      "ui/node_modules/@fontsource",
      pkg,
      "files",
      pkg + "-latin-500-normal.woff2",
    ),
  );
  styles.push(
    `@font-face{font-family:"${family}";src:url(data:font/woff2;base64,${bytes.toString("base64")});font-weight:100 900}`,
  );
}
try {
  for (const [i, name] of names.entries()) {
    const { w, h } = boards[name + ".dc.html"];
    const page = await browser.newPage({
      viewport: { width: i === 15 ? 900 : w, height: h },
    });
    await page.route("**/*", (r) => r.abort());
    await page.setContent(resources[name]);
    await page.addStyleTag({
      content:
        styles.join("") +
        "html,body{margin:0;background:#0b0d11}x-dc{display:block}helmet{display:contents}",
    });
    await page.evaluate((resources) => {
      for (const slot of document.querySelectorAll("dc-import")) {
        const source = new DOMParser().parseFromString(
          resources[slot.getAttribute("name")],
          "text/html",
        );
        const element = source.querySelector("x-dc");
        const map = element.querySelector("svg");
        map.dataset.mode = slot.getAttribute("mode") || "run";
        map.dataset.view = slot.getAttribute("view") || "rooms";
        slot.replaceWith(element);
      }
    }, resources);
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({
      path: join("design/screens", files[i]),
      animations: "disabled",
    });
    await page.close();
  }
} finally {
  await browser.close();
}
