"""Write CycloneDX inventories of the ARM runtime crates and production UI."""
from pathlib import Path
import json,subprocess,sys
out=Path(sys.argv[1]).resolve()
out.mkdir(parents=True,exist_ok=True)
target="aarch64-unknown-linux-musl"
metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--filter-platform",target,"--format-version","1"]))
tree=subprocess.check_output(["cargo","tree","--locked","--offline","-p","besenrein-service","-p","besenrein-supervisor","--target",target,"--edges","normal","--prefix","none","--format","{p}"],text=True)
runtime={tuple(line.split()[:2]) for line in tree.splitlines()}
components=[]
for p in metadata["packages"]:
    if (p["name"],"v"+p["version"]) not in runtime:continue
    component={"type":"library","name":p["name"],"version":p["version"],"purl":"pkg:cargo/"+p["name"]+"@"+p["version"]}
    if p["license"]:component["licenses"]=[{"expression":p["license"].replace("/"," OR ")}]
    components.append(component)
(out/"rust.cdx.json").write_text(json.dumps({"bomFormat":"CycloneDX","specVersion":"1.5","version":1,"components":components},indent=2)+"\n")
# npm's --omit=dev can drop runtime packages that also have devOptional
# paths, including React. Select the notice inventory from the complete graph.
npm = json.loads(subprocess.check_output(
    ["npm", "sbom", "--offline", "--package-lock-only", "--sbom-format=cyclonedx"], cwd="ui"
))
locked = json.loads(Path("ui/package-lock.json").read_text())["packages"]
runtime_npm = {
    (entry.get("name", path.rsplit("node_modules/", 1)[-1]), entry["version"])
    for path, entry in locked.items() if path and not entry.get("dev")
}
components = [c for c in npm["components"] if (c["name"], c["version"]) in runtime_npm]
if {(c["name"], c["version"]) for c in components} != runtime_npm:
    sys.exit("npm SBOM is missing a locked production package")
npm["components"] = components
refs = {npm["metadata"]["component"]["bom-ref"], *(c["bom-ref"] for c in components)}
npm["dependencies"] = [
    {"ref": edge["ref"], "dependsOn": [dep for dep in edge.get("dependsOn", []) if dep in refs]}
    for edge in npm["dependencies"] if edge["ref"] in refs
]
(out/"ui.cdx.json").write_text(json.dumps(npm, indent=2)+"\n")
print("Wrote Rust and npm CycloneDX inventories.")
