// bun run codegen: schema.graphql -> src/generated/entities.ts
import { readFileSync, writeFileSync } from "node:fs";
import { generateEntities } from "../src/codegen.js";

const sdl = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");
const target = new URL("../src/generated/entities.ts", import.meta.url);
writeFileSync(target, generateEntities(sdl));
console.log(`wrote ${target.pathname}`);
