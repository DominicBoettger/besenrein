const path = require("node:path");
const Robot = require(path.resolve(process.argv[2], "backend/lib/robots/midea/MideaValetudoRobot"));
const errors = {};
for (const type of [1, 2, 3]) {
    for (let code = 0; code <= 255; code++) {
        const error = Robot.prototype.mapErrorCode(type, code);
        if (!error.message.startsWith("Unknown error")) errors[error.vendorErrorCode] = error;
    }
}
process.stdout.write(JSON.stringify({dock: Robot.DOCK_STATUS_MAP, work: Robot.STATUS_MAP, errors}, null, 2) + "\n");
