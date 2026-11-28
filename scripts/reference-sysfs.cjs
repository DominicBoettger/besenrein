// Redirect only the pinned LinuxTools sysfs reads to the synthetic network fixture.
const fs = require("node:fs");
const path = require("node:path");
for (const method of ["readdirSync", "readFileSync"]) {
  const original = fs[method];
  fs[method] = function (name, ...args) {
    if (typeof name === "string" && /^\/sys\/class\/net(?:\/|$)/.test(name)) {
      name = path.join(process.env.J15_SYS_CLASS_NET, name.slice(14));
    }
    return original.call(fs, name, ...args);
  };
}
