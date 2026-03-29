"use strict";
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
const path = __importStar(require("path"));
describe("jest-preset — configuration", () => {
    test("jest-preset exports testSequencer and watchPlugins with correct values", () => {
        const preset = require("../jest-preset");
        // testSequencer
        expect(preset).toHaveProperty("testSequencer");
        expect(preset.testSequencer).toContain("sequencer");
        expect(path.isAbsolute(preset.testSequencer)).toBe(true);
        // watchPlugins
        expect(preset).toHaveProperty("watchPlugins");
        expect(Array.isArray(preset.watchPlugins)).toBe(true);
        expect(preset.watchPlugins).toHaveLength(1);
        expect(preset.watchPlugins[0]).toContain("watch-plugin");
        expect(path.isAbsolute(preset.watchPlugins[0])).toBe(true);
    });
});
//# sourceMappingURL=jest-preset.test.js.map