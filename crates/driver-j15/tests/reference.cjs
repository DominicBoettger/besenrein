// Drive actual pinned Valetudo capabilities against the Rust firmware simulator.
const path = require("node:path");
const readline = require("node:readline");
const Module = require("node:module");
const lib = path.resolve(process.argv[2]);
const reader = readline.createInterface({input: process.stdin});
const input = reader[Symbol.asyncIterator]();

// The test does not use log sinks, semantic protobufs, or obstacle identifiers.
const originalLoad = Module._load;
Module._load = function (request, parent, isMain) {
    if (request.endsWith("/Logger")) return {debug(){}, warn(){}};
    if (request === "./generated/midea_protobufs.js" || request === "uuid") return {};
    return originalLoad.call(this, request, parent, isMain);
};
const at = name => require(path.join(lib, name));
const Packet = at("msmart/MSmartPacket");
const Parser = at("msmart/BEightParser");
const Model = name => at("robots/midea/capabilities/Midea" + name);
const view = at("entities/state/attributes/StatusStateAttribute");
const write = value => process.stdout.write(JSON.stringify(value) + "\n");
let latest;
const presets = [];
const robot = {
    state: {getFirstMatchingAttributeByConstructor() { return latest; }},
    async sendCommand(frame) {
        write({frame});
        const result = await input.next();
        if (result.done) throw new Error("Simulator stream ended");
        return Packet.FROM_BYTES(Buffer.from(result.value, "hex"));
    },
    parseAndUpdateState(dto) {
        presets.push(dto.fan_level ?? dto.water_level ?? dto.station_work_status);
    },
    async pollState() {
        const result = await this.sendCommand(new Packet({messageType: 3, payload: Packet.buildPayload(1)}).toHexString());
        const dto = Parser.PARSE(result);
        latest = {value: dto.work_status === 6 ? view.VALUE.PAUSED : undefined};
        write({observed: [dto.work_status, dto.battery_percent]});
    }
};
async function main() {
    const basic = new (Model("BasicControlCapabilityV2"))({robot});
    for (const action of ["start", "pause", "start", "stop", "home"]) await basic[action]();
    for (const [capability, name, value] of [
        ["FanSpeedControlCapabilityV2", "high", 4],
        ["WaterUsageControlCapabilityV2", "low", 101],
        ["OperationModeControlCapabilityV2", "mop", 2]
    ]) {
        const control = new (Model(capability))({robot, presets: [{name, value}]});
        await control.selectPreset(name);
    }
    const dnd = new (Model("DoNotDisturbCapabilityV2"))({robot});
    await dnd.setDndConfiguration({enabled:true,start:{hour:23,minute:45},end:{hour:7,minute:10}});
    const readback = await dnd.getDndConfiguration();
    const carpet = new (Model("CarpetSensorModeControlCapabilityV2"))({robot});
    await carpet.setMode("off");
    const map = new (at("robots/midea/MideaMapParser"))({mapHacksProvider:{getRoomMetadata:()=>({})}});
    await map.update("map",process.argv[3]);
    write({result:{presets,dnd:readback,carpet:await carpet.getMode(),map:map.getCurrentMap()}});
}
main().catch(e=>{console.error(e);process.exitCode=1;}).finally(()=>reader.close());
