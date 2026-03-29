"use strict";
/**
 * Discovers source files from a project's tsconfig.json.
 *
 * Uses the TypeScript compiler API to parse tsconfig.json and resolve
 * include/exclude globs, ensuring the same file set that `tsc` would compile.
 */
var __createBinding = (this && this.__createBinding) || (Object.create ? (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    var desc = Object.getOwnPropertyDescriptor(m, k);
    if (!desc || ("get" in desc ? !m.__esModule : desc.writable || desc.configurable)) {
      desc = { enumerable: true, get: function() { return m[k]; } };
    }
    Object.defineProperty(o, k2, desc);
}) : (function(o, m, k, k2) {
    if (k2 === undefined) k2 = k;
    o[k2] = m[k];
}));
var __setModuleDefault = (this && this.__setModuleDefault) || (Object.create ? (function(o, v) {
    Object.defineProperty(o, "default", { enumerable: true, value: v });
}) : function(o, v) {
    o["default"] = v;
});
var __importStar = (this && this.__importStar) || (function () {
    var ownKeys = function(o) {
        ownKeys = Object.getOwnPropertyNames || function (o) {
            var ar = [];
            for (var k in o) if (Object.prototype.hasOwnProperty.call(o, k)) ar[ar.length] = k;
            return ar;
        };
        return ownKeys(o);
    };
    return function (mod) {
        if (mod && mod.__esModule) return mod;
        var result = {};
        if (mod != null) for (var k = ownKeys(mod), i = 0; i < k.length; i++) if (k[i] !== "default") __createBinding(result, mod, k[i]);
        __setModuleDefault(result, mod);
        return result;
    };
})();
Object.defineProperty(exports, "__esModule", { value: true });
exports.discoverSourceFiles = discoverSourceFiles;
const path = __importStar(require("path"));
const ts = __importStar(require("typescript"));
/**
 * Reads `tsconfig.json` in the given directory and returns the absolute paths
 * of all `.ts`/`.tsx` files matching its `include`/`exclude` configuration.
 *
 * Falls back to an empty array if tsconfig.json is missing or contains no
 * matching files.
 */
function discoverSourceFiles(cwd) {
    const configPath = path.join(cwd, "tsconfig.json");
    const configFile = ts.readConfigFile(configPath, ts.sys.readFile);
    if (configFile.error) {
        return [];
    }
    const parsed = ts.parseJsonConfigFileContent(configFile.config, ts.sys, cwd);
    return parsed.fileNames;
}
//# sourceMappingURL=discovery.js.map