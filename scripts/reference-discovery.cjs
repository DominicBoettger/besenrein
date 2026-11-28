// Generate the installed Home Assistant contract from an isolated upstream checkout.
const path = require("node:path");
const checkout = path.resolve(process.argv[2]);
if (require(path.join(checkout, "package.json")).version !== "2026.02.0") {
    throw new Error("Discovery generation requires installed Valetudo 2026.02.0");
}
const root = path.join(checkout, "backend/lib");
const upstream = module => require(path.join(root, module));
const Tools = upstream("utils/Tools");
const HassController = upstream("mqtt/homeassistant/HassController");
const Anchor = upstream("mqtt/homeassistant/HassAnchor");
const AnchorProvider = upstream("mqtt/homeassistant/HassAnchorProvider");
const RobotHandle = upstream("mqtt/handles/RobotMqttHandle");
const {CAPABILITY_TYPE_TO_HANDLE_MAPPING: handles} = upstream("mqtt/handles/HandleMappings");
const id = "FixtureRobot";
const prefix = "fixtureprefix";
const robot = {
    capabilities: {}, state: {subscribe() {}},
    getManufacturer: () => "Eureka", getModelName: () => "J15 Max Ultra",
    getModelDetails: () => ({supportedAttachments: ["mop"], supportedDockComponents: []}),
    hasCapability(name) { return Object.hasOwn(this.capabilities, name); }
};
const presets = {
    FanSpeedControlCapability: ["min","low","medium","high"],
    OperationModeControlCapability: ["vacuum_and_mop","vacuum","mop","vacuum_then_mop"],
    WaterUsageControlCapability: ["min","low","medium","high","max"]
};
for (const name of Object.keys(handles)) {
    if (["GoToLocationCapability","ConsumableMonitoringCapability","TotalStatisticsCapability"].includes(name)) continue;
    robot.capabilities[name] = {
        getType: () => name, getPresets: () => presets[name],
        getProperties: () => ({availableStatistics: ["time","area"], supportedModes: ["avoid","off","lift"]})
    };
}
Tools.GET_VALETUDO_VERSION = () => "fixture-version";
Tools.GET_ZEROCONF_HOSTNAME = () => "valetudo-fixturerobot.local";
const controller = {
    currentConfig: {customizations: {topicPrefix: prefix}, identity: {identifier: id}},
    hassAnchorProvider: new AnchorProvider(),
    withHass(callback) { callback(this.hass); }
};
controller.hass = new HassController({controller, robot, config: {get: () => ({})}, friendlyName:"Fixture Name"});
async function main() {
    const options = {robot, controller, baseTopic:prefix, topicName:id, friendlyName:"Fixture Name",
        optionalExposedCapabilities:Object.keys(robot.capabilities), valetudoEventStore:{}};
    const tree = new RobotHandle(options);
    for (const name of ["Battery","Status","Attachment","DockStatus"]) {
        const Handle = upstream("mqtt/status/" + name + "StateMqttHandle");
        tree.registerChild(new Handle({...options,parent:tree}));
    }
    await controller.hassAnchorProvider.getTopicReference(Anchor.REFERENCE.AVAILABILITY).post(prefix + "/" + id + "/$state");
    const catalog = {};
    function visit(handle) {
        for (const component of handle.hassComponents) {
            const payload = controller.hassAnchorProvider.resolveTopicReferences(component.getAutoconfInternal());
            if (!payload) throw new Error("Missing anchor for " + component.componentId);
            catalog[component.getAutoconfTopic()] = payload;
        }
        handle.children.forEach(visit);
    }
    visit(tree);
    process.stdout.write(JSON.stringify(catalog,null,2) + "\n");
}
main().catch(error => { console.error(error); process.exitCode = 1; });
