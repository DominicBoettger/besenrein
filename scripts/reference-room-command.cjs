// Generate a source-derived room command using the preset values from a C9 status report.
const fs = require("node:fs");
const path = require("node:path");
const reference = path.resolve(process.argv[2]);
if (require(path.join(reference, "package.json")).version !== "2026.02.0") {
    throw new Error("Expected the installed Valetudo 2026.02.0 source");
}
const RoomCleanup = require(path.join(reference, "backend/lib/robots/midea/capabilities/MideaMapSegmentationCapabilityV2"));
const capture = path.join(__dirname, "../fixtures/captures/C9/third-run/room_start.jsonl");
const lines = fs.readFileSync(capture, "utf8").trim().split("\n");
const status = lines.map(line => Buffer.from(JSON.parse(line).frame_hex, "hex"))
    .find(frame => frame.length === 86 && frame[12] === 0x01);
const payload = status.subarray(10, -1);
const presets = {fan_speed: payload[8], water_grade: payload[10], operation_mode: payload[34]};
const robot = {
    state: {getFirstMatchingAttribute(query) { return {metaData: {rawValue: presets[query.attributeType]}}; }},
    sendCommand(hex) { process.stdout.write(hex + "\n"); }
};
RoomCleanup.prototype.executeSegmentAction.call({robot}, [{id: "6"}, {id: "5"}], {iterations: 2, customOrder: true})
    .catch(error => { console.error(error); process.exitCode = 1; });
