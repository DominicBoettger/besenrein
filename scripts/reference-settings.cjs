// Replay C12 through unmodified Valetudo capability setters using an in-memory transport.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const reference = path.resolve(process.argv[2]);
const version = require(path.join(reference, "package.json")).version;
const root = path.join(reference, "backend/lib/robots/midea");
const Robot = require(path.join(root, "MideaJ15MaxUltraValetudoRobot"));
const capabilities = require(path.join(root, "capabilities"));
const QuirkFactory = require(path.join(root, "MideaQuirkFactory"));
const Packet = require(path.join(reference, "backend/lib/msmart/MSmartPacket"));
const captureDir = path.join(__dirname, "../fixtures/captures/C12");
const archives = process.argv.length > 3 ? process.argv.slice(3) :
    ["first-run/windows.jsonl", "corrected-run/switches.jsonl", "corrected-run/quirks.jsonl"].map(file => path.join(captureDir, file));
const registrations = {
    fan_speed: ["MideaFanSpeedControlCapabilityV2", "selectPreset", Robot.FAN_SPEEDS],
    operation_mode: ["MideaOperationModeControlCapabilityV2", "selectPreset", Robot.OPERATION_MODES],
    water_grade: ["MideaWaterUsageControlCapabilityV2", "selectPreset", Robot.HIGH_RESOLUTION_WATER_GRADES],
    speaker_volume: ["MideaSpeakerVolumeControlCapabilityV2", "setVolume"],
    do_not_disturb: ["MideaDoNotDisturbCapabilityV2", "setDndConfiguration"],
    CarpetSensorModeControl: ["MideaCarpetSensorModeControlCapabilityV2", "setMode"],
    MopDockMopWashTemperatureControl: ["MideaMopDockMopWashTemperatureControlCapability", "setTemperature"],
    MopDockMopDryingTimeControl: ["MideaMopDockMopDryingTimeControlCapability", "setDuration"],
    AutoEmptyDockAutoEmptyIntervalControl: ["MideaAutoEmptyDockAutoEmptyIntervalControlCapabilityV3", "setInterval"],
    AutoEmptyDockAutoEmptyDurationControl: ["MideaAutoEmptyDockAutoEmptyDurationControlCapabilityV2", "setDuration"],
    CleanRouteControl: ["MideaCleanRouteControlCapability", "setRoute"],
    KeyLock: ["MideaKeyLockCapabilityV2"],
    ObstacleAvoidanceControl: ["MideaObstacleAvoidanceControlCapability"],
    PetObstacleAvoidanceControl: ["MideaPetObstacleAvoidanceControlCapability"],
    CarpetModeControl: ["MideaCarpetModeControlCapabilityV3"],
    CameraLightControl: ["MideaCameraLightControlCapability"],
    MopTwistControl: ["MideaMopTwistControlCapabilityV2"],
    MopExtensionControl: ["MideaMopExtensionControlCapability"],
    CollisionAvoidantNavigationControl: ["MideaCollisionAvoidantNavigationControlCapability"],
    MopDockMopAutoDryingControl: ["MideaMopDockMopAutoDryingControlCapability"],
    MopExtensionFurnitureLegHandlingControl: ["MideaMopExtensionFurnitureLegHandlingControlCapability"]
};

async function encode(window) {
    const sent = [];
    const robot = {
        parseAndUpdateState() {},
        async sendCommand(hex) {
            const packet = Packet.FROM_BYTES(Buffer.from(hex, "hex"));
            const operation = packet.payload[2];
            if (packet.messageType === Packet.MESSAGE_TYPE.SETTING) {
                sent.push(hex);
                return {payload: Packet.buildPayload(operation, Buffer.from([0]))};
            }
            if (operation === 1 && typeof window.ai_recognition_enabled === "boolean") {
                const values = Buffer.alloc(72);
                values[53 - 3] = window.ai_recognition_enabled ? 32 : 0;
                return new Packet({messageType: packet.messageType, payload: Packet.buildPayload(operation, values)});
            }
            const preparation = window.preparation.find(item => parseInt(item.page, 16) === operation);
            assert.ok(preparation, `missing captured read-modify-write page for ${window.setting}`);
            const payload = Buffer.from([0xaa, preparation.prefix_byte ?? 1, operation, ...preparation.values]);
            return new Packet({messageType: packet.messageType, payload});
        }
    };
    if (window.quirk_id) {
        await new QuirkFactory({robot}).getQuirk(window.quirk_id).setter(window.requested);
        return sent;
    }
    const [name, method, presets] = registrations[window.setting];
    const capability = Object.create(capabilities[name].prototype);
    capability.robot = robot;
    if (presets) capability.presets = Object.entries(presets).map(([name, value]) => ({name, value}));
    if (method) await capability[method](window.requested);
    else await capability[window.requested ? "enable" : "disable"]();
    return sent;
}

async function main() {
    const windows = archives.flatMap(file => fs.readFileSync(file, "utf8").trim().split("\n").map(line => JSON.parse(line)));
    let writes = 0;
    for (const window of windows.filter(window => window.http === 200)) {
        const expected = window.settings.filter(frame => frame.direction === "to-firmware").map(frame => frame.hex);
        assert.deepEqual(await encode(window), expected, window.setting + " " + window.phase);
        writes += expected.length;
    }

    const [high] = await encode({setting: "water_grade", requested: "high"});
    const highValue = Packet.FROM_BYTES(Buffer.from(high, "hex")).payload[3];
    assert.equal(highValue, ({"2026.02.0": 120, "2026.10.0": 122})[version]);
    console.log(`${version}: ${writes} captured settings match. Source-only high water = ${highValue}.`);
}
main().catch(error => { console.error(error); process.exitCode = 1; });
