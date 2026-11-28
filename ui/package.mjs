import {
  readFile,
  writeFile,
  mkdir,
  cp,
  readdir,
  lstat,
  stat,
  unlink,
} from "node:fs/promises";
import { join, relative } from "node:path";
import { gzipSync } from "node:zlib";
const source = "dist",
  output = process.argv[2];
const read = (path) => readFile(path, "utf8");
const manifest = JSON.parse(await read(join(source, ".vite/manifest.json")));
const entry = Object.values(manifest).find((f) => f.isEntry);
const initialFiles = new Set();
function collectInitial(chunk) {
  if (initialFiles.has(chunk.file)) return;
  initialFiles.add(chunk.file);
  for (const style of chunk.css || []) initialFiles.add(style);
  for (const dependency of chunk.imports || [])
    collectInitial(manifest[dependency]);
}
collectInitial(entry);
let initial = 0;
for (const filename of initialFiles)
  initial += gzipSync(await readFile(join(source, filename)), {
    level: 9,
  }).length;
if (initial > 180 * 1024) throw Error("Initial gzip budget exceeded");
const notices = [];
const lock = JSON.parse(await read("package-lock.json"));
for (const [name, info] of Object.entries(lock.packages)) {
  if (!name || info.dev) continue;
  if (!["MIT","0BSD","OFL-1.1"].includes(info.license))
    throw Error("Missing or disallowed production npm license for " + name);
  const files = (await readdir(name)).filter((f) =>
    /^(licen[sc]e|notice|ofl)(\.|$)/i.test(f),
  );
  if (
    !files.length &&
    name.startsWith("node_modules/@radix-ui/") &&
    info.license === "MIT"
  ) {
    notices.push(
      name +
        " " +
        info.version +
        "\n" +
        (await read("node_modules/@radix-ui/react-dialog/LICENSE")),
    );
    continue;
  }
  if (!files.length && name === "node_modules/react-remove-scroll-bar") {
    notices.push(
      name +
        " " +
        info.version +
        "\n" +
        (await read("licenses/react-remove-scroll-bar.txt")),
    );
    continue;
  }
  if (!files.length) throw Error("Missing license for " + name);
  for (const f of files)
    notices.push(
      name + " " + info.version + "\n" + (await read(join(name, f))),
    );
}
await mkdir(join(source, "licenses"), { recursive: true });
await writeFile(join(source, "licenses/frontend.txt"), notices.join("\n\n"));
await unlink(join(source, ".vite/manifest.json"));
await writeFile(
  join(source, "index.html.gz"),
  gzipSync(await readFile(join(source, "index.html")), { level: 9 }),
);
for (const f of await readdir(join(source, "assets")))
  if (/\.(js|css)$/.test(f))
    await writeFile(
      join(source, "assets", f + ".gz"),
      gzipSync(await readFile(join(source, "assets", f)), { level: 9 }),
    );
async function files(dir) {
  const out = [];
  for (const name of await readdir(dir)) {
    const p = join(dir, name);
    const metadata = await lstat(p);
    if (metadata.isDirectory()) out.push(...(await files(p)));
    else if (metadata.isFile()) out.push(p);
    else throw Error("Unexpected UI filesystem entry: " + p);
  }
  return out;
}
const built = await files(source);
let total = 0;
for (const p of built) total += (await stat(p)).size;
if (total > 2 * 1024 * 1024) throw Error("Installed UI exceeds 2 MiB");
const names = new Set(built.map((p) => relative(source, p)));
const obsolete = [];
const generatedChunk =
  /^assets\/(?:index|Saved|Tools|JobOptions|inter-latin-500-normal|space-grotesk-latin-500-normal)-[\w-]{8}\.(?:css|js|woff2)(?:\.gz)?$/;
for (const path of await files(output)) {
  const name = relative(output, path);
  if (names.has(name)) continue;
  if (!generatedChunk.test(name))
    throw Error(
      "Use a clean J15 UI output directory. Unexpected file: " + name,
    );
  obsolete.push(path);
}
await cp(source, output, { recursive: true });
for (const path of obsolete) await unlink(path);
let installedBytes = 0;
for (const path of await files(output))
  installedBytes += (await stat(path)).size;
if (installedBytes !== total)
  throw Error("Installed UI size differs from staged assets");
console.log(JSON.stringify({ initialGzipBytes: initial, installedBytes }));
