import type { Config } from "jest";

const config: Config = {
  transform: {
    "^.+\\.tsx?$": "@swc/jest",
  },
  testEnvironment: "node",
  roots: ["<rootDir>"],
  testMatch: ["**/__tests__/**/*.test.ts"],
};

export default config;
