// Run February's MQTT controller and discovery handles with deterministic J15 inputs.
const fs = require("node:fs");
const path = require("node:path");
const [reference, configPath] = process.argv.slice(2);
const upstream = (name) => require(path.join(reference, "backend/lib", name));
const fixture = (name) =>
  JSON.parse(
    fs.readFileSync(path.join(__dirname, "../fixtures/captures", name)),
  );
if (process.env.J15_SYS_CLASS_NET) require("./reference-sysfs.cjs");
const config = JSON.parse(fs.readFileSync(configPath));
const Controller = upstream("mqtt/MqttController");
const Tools = upstream("utils/Tools");
Tools.GET_VALETUDO_VERSION = () =>
  require(path.join(reference, "package.json")).version;
const capabilities = {};
const attributes = fixture("C6/attributes-twice.json").samples[0];
const presets = {
  FanSpeedControlCapability: ["min", "low", "medium", "high"],
  OperationModeControlCapability: [
    "vacuum_and_mop",
    "vacuum",
    "mop",
    "vacuum_then_mop",
  ],
  WaterUsageControlCapability: ["min", "low", "medium", "high", "max"],
};
for (const key of fixture("C2/capabilities.json").ordered_ids) {
  capabilities[key] = {
    getType: () => key,
    getPresets: () => presets[key],
    getStatistics: () => [],
    getProperties: () => ({
      availableStatistics: ["time", "area"],
      supportedModes: ["avoid", "off", "lift"],
    }),
    getWifiStatus: () => ({ details: {} }),
    getVolume: () => 55,
    getMode: () => "avoid",
    isEnabled: () => false,
  };
}
const robot = {
  capabilities,
  hasCapability: (name) => Object.hasOwn(capabilities, name),
  getManufacturer: () => "Eureka",
  getModelName: () => "J15 Max Ultra",
  getModelDetails: () => ({
    supportedAttachments: ["mop"],
    supportedDockComponents: [],
  }),
  onMapUpdated() {},
  pollState() {},
  state: {
    subscribe() {},
    unsubscribe() {},
    map: null,
    getFirstMatchingAttribute: (m) =>
      attributes.find(
        (a) =>
          a.__class === m.attributeClass &&
          (!m.attributeType || m.attributeType === a.type) &&
          (!m.attributeSubType || m.attributeSubType === a.subType),
      ) ?? null,
  },
};
const controller = new Controller({
  robot,
  config: { get: (k) => config[k] ?? {}, onUpdate() {} },
  valetudoEventStore: { onEventsUpdated() {}, getAll: () => [] },
  valetudoHelper: {
    onFriendlyNameChanged() {},
    getFriendlyName: () => config.valetudo.customizations.friendlyName,
  },
});
for (const name of ["Battery", "Status", "Attachment", "DockStatus"]) {
  const Handle = upstream("mqtt/status/" + name + "StateMqttHandle");
  controller.robotHandle.registerChild(
    new Handle({ robot, controller, parent: controller.robotHandle }),
  );
}
